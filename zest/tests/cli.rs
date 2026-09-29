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
    let out = install_in(&d, &[]);
    assert!(out.status.success(), "install exited {:?}: {}", out.status, String::from_utf8_lossy(&out.stderr));

    let brief = fs::read_to_string(d.join("zest.md")).expect("zest.md was not written");
    // The brief has to name every tool, or an agent reading it will not know they exist.
    for tool in ["grove", "magnus", "pith", "rind", "peel"] {
        assert!(brief.contains(tool), "zest.md never mentions {}", tool);
    }
    assert!(brief.contains("MANDATORY"), "the brief lost its imperative framing");

    // Nothing says which agent is used, so AGENTS.md — the file most of them read.
    let agents = fs::read_to_string(d.join("AGENTS.md")).expect("AGENTS.md was not created");
    assert!(agents.contains("<!-- zest:start -->") && agents.contains("<!-- zest:end -->"), "pointer block not fenced");
    assert!(agents.contains("[zest.md](zest.md)"), "the pointer does not point at zest.md:\n{}", agents);
    for other in ["CLAUDE.md", "GEMINI.md"] {
        assert!(!d.join(other).exists(), "{} was created for an agent nobody uses", other);
    }
}

/// `install` looks at `$HOME` to see which agents this machine runs, so every install
/// test gets an empty one of its own — the developer's real `~/.claude` must not decide
/// what a test sees.
fn install_in(dir: &PathBuf, args: &[&str]) -> Output {
    let home = dir.join(".home");
    fs::create_dir_all(&home).unwrap();
    Command::new(bin()).current_dir(dir).env("HOME", &home).arg("install").args(args).output().unwrap()
}

fn git(dir: &PathBuf, args: &[&str]) -> Output {
    Command::new("git").current_dir(dir).args(args).output().unwrap()
}

fn git_init(dir: &PathBuf) {
    for a in [&["init", "-q"][..], &["config", "user.email", "t@t"], &["config", "user.name", "t"]] {
        git(dir, a);
    }
}

/// The project's own config dirs say which agents it uses: a `.claude/` means Claude
/// Code, which reads CLAUDE.md and not AGENTS.md.
#[test]
fn install_wires_the_agent_the_project_uses() {
    let d = workdir("install_detect_project");
    fs::create_dir_all(d.join(".claude")).unwrap();
    assert!(install_in(&d, &[]).status.success());
    assert!(fs::read_to_string(d.join("CLAUDE.md")).unwrap().contains("<!-- zest:start -->"));
    assert!(!d.join("AGENTS.md").exists(), "AGENTS.md was created although the project only uses Claude");
}

/// No sign in the project → the agents this machine has run decide.
#[test]
fn install_falls_back_to_the_agents_this_machine_runs() {
    let d = workdir("install_detect_home");
    fs::create_dir_all(d.join(".home/.gemini")).unwrap();
    assert!(install_in(&d, &[]).status.success());
    assert!(fs::read_to_string(d.join("GEMINI.md")).unwrap().contains("<!-- zest:start -->"));
    assert!(!d.join("AGENTS.md").exists());
}

/// `--for` overrides detection; an agent it does not know is a usage error, not a guess.
#[test]
fn install_for_names_the_agents_outright() {
    let d = workdir("install_for");
    fs::create_dir_all(d.join(".claude")).unwrap();
    assert!(install_in(&d, &["--for", "codex"]).status.success());
    assert!(d.join("AGENTS.md").exists() && !d.join("CLAUDE.md").exists());
    assert_eq!(install_in(&d, &["--for", "nonsense"]).status.code(), Some(2));
    assert_eq!(install_in(&d, &["--for"]).status.code(), Some(2));
}

/// The brief only changes behaviour if it draws BOTH halves of the line: what zest owns,
/// and what still belongs to grep. Half a rule is how an agent learns to distrust it.
#[test]
fn the_brief_states_the_whole_boundary() {
    let d = workdir("install_boundary");
    assert!(install_in(&d, &[]).status.success());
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

    assert!(install_in(&d, &[]).status.success());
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
    git_init(&d);
    fs::write(d.join("CLAUDE.md"), "# Rules\n").unwrap();
    assert!(install_in(&d, &[]).status.success());
    let once = fs::read_to_string(d.join("CLAUDE.md")).unwrap();
    let excl_once = fs::read_to_string(d.join(".git/info/exclude")).unwrap();
    assert!(install_in(&d, &[]).status.success());
    let twice = fs::read_to_string(d.join("CLAUDE.md")).unwrap();

    assert_eq!(once, twice, "a second install changed the file");
    assert_eq!(twice.matches("<!-- zest:start -->").count(), 1, "the pointer block was duplicated");
    assert_eq!(excl_once, fs::read_to_string(d.join(".git/info/exclude")).unwrap(), "the exclude rule was stacked");
}

/// The generated brief is disposable, so it is git-ignored — but a file the project
/// deliberately tracks (CLAUDE.md usually is) must never be.
#[test]
fn install_never_lets_the_brief_be_pushed() {
    let d = workdir("install_ignore");
    git_init(&d);
    fs::write(d.join("CLAUDE.md"), "# Rules\n").unwrap();
    git(&d, &["add", "CLAUDE.md"]);
    git(&d, &["commit", "-qm", "i"]);

    assert!(install_in(&d, &[]).status.success());
    let exclude = fs::read_to_string(d.join(".git/info/exclude")).unwrap();
    assert!(exclude.lines().any(|l| l == "/zest.md"), "zest.md not excluded:\n{}", exclude);
    // The rule lives in .git/, so there is nothing to commit for it either.
    assert!(!d.join(".gitignore").exists(), "install wrote a .gitignore that would be pushed");
    let status = String::from_utf8_lossy(&git(&d, &["status", "--porcelain"]).stdout).to_string();
    assert!(!status.contains("zest.md"), "zest.md shows up as committable:\n{}", status);
    assert!(status.contains("CLAUDE.md"), "the pointer in the tracked CLAUDE.md should be a normal change:\n{}", status);
}

/// Run from a subdirectory, the brief still lands at the repo root, next to the
/// instruction files that link to it.
#[test]
fn install_writes_at_the_repo_root() {
    let d = workdir("install_root");
    git_init(&d);
    fs::create_dir_all(d.join("src/deep")).unwrap();
    assert!(install_in(&d.join("src/deep"), &[]).status.success());
    assert!(d.join("zest.md").exists() && d.join("AGENTS.md").exists());
    assert!(!d.join("src/deep/zest.md").exists());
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

/// `zest mcp` speaks JSON-RPC on stdio: it initialises, lists its one tool, and a
/// `tools/call` runs the same command line the CLI would — exit code included, and a
/// "no match" (exit 1) is an answer, not a tool error.
#[test]
fn mcp_serves_the_cli_as_one_tool() {
    use std::io::{BufRead, BufReader, Write};
    let d = workdir("mcp");
    let mut child = Command::new(bin())
        .current_dir(&d)
        .arg("mcp")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut out = BufReader::new(child.stdout.take().unwrap());
    let mut ask = |msg: &str| -> String {
        writeln!(stdin, "{}", msg).unwrap();
        stdin.flush().unwrap();
        let mut line = String::new();
        out.read_line(&mut line).unwrap();
        line
    };
    let init = ask(r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18","capabilities":{},"clientInfo":{"name":"t","version":"0"}}}"#);
    assert!(init.contains(r#""name":"zest""#) && init.contains(r#""tools""#), "{}", init);
    // A notification gets no reply, so the next line read belongs to tools/list.
    let list = ask(concat!(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#, "\n", r#"{"jsonrpc":"2.0","id":2,"method":"tools/list"}"#));
    assert!(list.contains(r#""id":2"#) && list.contains(r#""inputSchema""#), "{}", list);

    let hit = ask(r#"{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"zest","arguments":{"args":["pith","callers","helper"]}}}"#);
    assert!(hit.contains("m.c:2") && hit.contains("[exit 0]") && hit.contains(r#""isError":false"#), "{}", hit);
    let miss = ask(r#"{"jsonrpc":"2.0","id":4,"method":"tools/call","params":{"name":"zest","arguments":{"args":["pith","callers","nothing_here"]}}}"#);
    assert!(miss.contains("[exit 1]") && miss.contains(r#""isError":false"#), "{}", miss);
    let bad = ask(r#"{"jsonrpc":"2.0","id":5,"method":"nope"}"#);
    assert!(bad.contains("-32601"), "{}", bad);
    drop(ask);
    drop(stdin);
    assert!(child.wait().unwrap().success());
}
