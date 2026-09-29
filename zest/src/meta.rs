//! zest meta-commands: shell completions, `zest install` (drop an AI brief into the
//! project and wire it into the agent-instruction file), and `zest man`. All content is
//! baked into the binary — a single source of truth that travels with the tool.

use std::path::Path;

/// The AI brief `zest install` drops into a project — tight, imperative, mandatory.
pub const ZEST_MD: &str = r#"# Using zest in this project — MANDATORY

**zest is installed here and is the REQUIRED first tool for every structural code
question.** One binary, five tools, deterministic: exact AST + git, **no LLM, no index,
no network**, sub-second, real exit codes. Languages: C, C++, Rust, JavaScript,
TypeScript/TSX, PHP, Python, Go, Java, Ruby, C#, Kotlin.

## The rule — and where it stops

**A structural question about code in one of those languages → zest, ONE call, before
`grep`/`rg`/`find`/`sed`/Read.** Reaching for a text tool there is a defect in this
project, not a style choice: text search cannot compute reachability, cannot tell a
mutation from a read, cannot name the function that owns a line, and returns prose you
then have to guess about.

**Anything that is not that → grep/rg/find, directly.** zest is not a general search
engine, and a wasted zest call costs a round-trip like any other. Both halves of the
line are drawn below. Same question → one tool → act.

## Where zest is the ONLY tool that can answer — never grep these

| The question | The call | Why grep/find/Read cannot |
|---|---|---|
| is this code reached at all? | `zest pith dead` · `zest pith reachable <sym>` | it is a closure over the call graph; no text search computes it |
| is it wired as a callback / in an ops table? | `zest pith dispatch <sym>` | the name appears as a *value*, not a call — identical text, different meaning |
| what breaks if I change this? | `zest pith impact <sym>` · `zest pith path <a> <b>` | transitive reach + test coverage; grep sees one hop and no tests |
| who calls it — and from which function? | `zest pith callers <sym>` | grep gives a line; only the AST knows the function that encloses it |
| who MUTATES this vs who READS it? | `zest pith writes <sym>` / `zest pith reads <sym>` | an assignment and a read are the same token to grep |
| the exact body / signature / fields | `zest pith show`/`sig`/`members <sym>` | AST extent — no whole-file Read, no guessing where the body ends |
| **the error says `file:412` — what IS that?** | `zest pith at <file>:<line>` (or `zest <file>:<line>`) | only the AST knows which definition spans a line; grep can only show you the line again |
| **a whole panic / traceback / compiler log** | `cargo test 2>&1 \| zest pith at -` | every frame resolved to its symbol in one call |
| **what is in this file?** | `zest pith outline <file>` (or `zest <file>`) | 2000 lines → its 40 definitions, with spans and signatures |
| **what did I just change, at symbol level?** | `zest pith changed [--since REF]` | git speaks in line hunks; this names the SYMBOLS, each with blast radius + coverage |
| **which test covers this?** | `zest pith tests <sym>` | a test name you can run, not "covered: yes" |
| what is long here, and who would it break? | `zest pith big` | ranked by the AST's own extent + caller counts; a brace counter is a guess |
| what does this macro/constant come out to? | `zest pith expand 'A + B*2'` | resolves `#define` chains transitively, then evaluates the integer math |
| is my claim actually true? | `zest pith verify exists\|calls\|writes\|cite …` | an exit code, not a wall of text — and a substring hit never fools it |
| this symbol's own history | `zest pith history <sym>` · `zest peel when\|blame <sym>` | git at SYMBOL granularity; a file's log is noise |
| which commit broke it? | `zest peel suspects <sym>` · `zest peel regress --test '<cmd>'` | ranked blame in seconds, then a driverless bisect that restores the tree |
| what IS this codebase? | `zest grove map` | shape, module graph + cycles, load-bearing symbols, churn, dead code, RISK, and the build/test/run commands — one board |
| do the docs still tell the truth? | `zest grove check <f.md>` · `zest grove stale` · `zest grove api` | every backticked symbol and `path:line` proved against the tree — exit 1 = the docs lie |
| everything about one symbol at once | `zest <symbol>` | one board (sig, callers, callees, blast, tested?, wiring, last change) + what to do next |
| **everything needed to CHANGE one symbol** | `zest pith ctx <sym>` | body + every helper's signature and doc + every caller + blast, in one call instead of five |
| who writes vs reads a FILE, across processes | `zest pith trace <path>` | crosses repo/process boundaries a single call graph cannot see |
| is the service up, and why not? | `zest rind why <service>` | one verdict line from systemd + /proc instead of a screen of `systemctl status` |
| rename a symbol everywhere | `zest pith edit` (`rename old new`) | `sed` rewrites the word inside strings, comments and longer identifiers; the AST renames only the symbol |
| land a change that touches several symbols/files | `zest pith edit --plan F --check '<cmd>'` | resolved to byte ranges before anything is written, re-parsed so a syntax error never reaches disk, then one check — and every file restored if it fails. A per-file editor leaves half a change on disk |

## Where grep/rg/find are correct — do not spend a zest call

- **Files zest does not parse:** shell, YAML/TOML/JSON, Markdown prose, HTML/CSS, SQL,
  Dockerfiles, `.env`, logs, and any language outside the list above.
- **Finding files by name or glob** → `find` / `ls`.
- **Non-identifier text:** a log message, a comment phrase, a URL, a config key. If you
  are already sweeping source, `zest pith grep -E '<regex>'` keeps the output contract;
  otherwise plain `rg` is the right tool.
- **Reading a file you are about to rewrite whole** → Read it.

## Read this before you trust an answer

- **Homonyms are separate functions, and pith keeps them apart.** The call graph is keyed
  per definition SITE, and each call resolves by what the call site says (module path,
  type, import, `#include`), then the nearest definition by path — so
  `run` in six crates is six symbols, not one merged blast radius. What is still on you:
  a query for a bare ambiguous name answers as the UNION of them and says so
  (`'run' is defined 18 times … narrow with --path`). Take the hint — `--path <substr>`
  scopes it, `zest pith defs <name>` lists the namesakes.
- **`dead` is source-level** — reachable from main/exports/callbacks/tests. A definition
  behind `#[cfg]`/`#if`/`//go:build` is flagged with its condition, not evaluated, and
  the linker is not modelled; pair it with `--gc-sections` before deleting anything.
- **Scope is the PROJECT, not your cwd.** Walks start at the git top-level, so an answer
  from a subdirectory is not silently missing the rest of the repo. `--here` scopes back
  down; `--path <substr>` scopes by name.
- **"No match" is an ANSWER** (exit 1), not a failure. Do not re-ask grep hoping for a
  different one.
- **`peel regress` refuses a dirty tree** (exit 2) — a bisect checks commits out. Commit
  or stash first.

## About to… → do this instead (the rest is in the table above)

| About to… | Do this instead |
|---|---|
| open a repo you don't know | `zest grove map` — do NOT read the README first |
| write or update documentation | `zest grove doc <sym>` (or `<path/>` for a whole module) — signature, whole doc block, params, writes/reads, **real call sites as usage examples**, covering tests, last commit. It gathers facts; you write the prose |
| ship a `.md` you just wrote | `zest grove check <file.md>` — exit 1 = you cited something that does not exist |
| pick what to document next | `zest grove api` — the public surface ranked, undocumented first |
| sweep for a PATTERN, not a symbol | `zest pith grep -E 'popen\(|system\('` — `--regex`/`-E` IS supported |
| change ANY code | `zest pith edit --plan F --check '<build/test>'` — the default way to write a change: body/decl/insert/delete/rename, any number of symbols and files, one check, all-or-nothing. Do not hand-edit by line number and do not `sed` |
| change exactly one body | `zest pith apply X --body-file F --check '<build/test>'` — the one-op shortcut for the same engine |
| rename anything | a `rename old new` line in the plan — never `sed -i`, which mangles strings and comments |

## Full command reference

```
zest <symbol>                     FIRST LOOK — the decision board (= zest magnus <symbol>)

zest grove map                    what IS this codebase, one ranked board
zest grove doc <symbol>           every fact needed to document it (generates no prose)
zest grove doc  <path/>           the same dossier for a whole module/directory
zest grove api  [path|name]       the public surface, ranked — what to document first
zest grove stale [file.md …]      which docs the code moved on from (git dates)
zest grove check [file.md …]      prove the docs against the code — exit 1 = they lie
      … --api --strict --history  undocumented exports · loose names · deleted vs never-true

zest pith at <file>:<line>        WHICH SYMBOL owns this line (`at -` = scrape a traceback)
zest pith outline <file|dir>      the skeleton: every definition, its span, its signature
zest pith files [<substr>]        every source file in scope, with size and language
zest pith read <file>[:A-B]       the file's own bytes, line-numbered — whole or ranged
zest pith ctx <sym>               EVERYTHING needed to change it: body + every helper's
                                  signature + every caller + blast, in ONE call
zest pith defs|sig|show <sym>     definition site · signature+doc · verbatim body
zest pith callers|calls|callees <sym>     who calls it · its call sites · what it calls
zest pith refs|reads|writes <sym>         all references · consumers · mutators
zest pith members <type>          fields / properties of a struct, class or enum
zest pith dispatch <sym>          callback / ops-table wiring (invisible to grep)
zest pith symbols <substr>        every defined symbol matching a substring
zest pith big | dead | reachable <sym>    complexity · unreachable code · is it reached
zest pith path <a> <b> | impact <sym>     call chain · blast radius
zest pith grep -E '<regex>'       pattern sweep with a real regex
zest pith expand '<macro expr>'   resolve #define chains, then evaluate
zest pith trace <path>            writers vs readers of a FILE, across processes
zest pith history|cochange <sym>  its commits · files that change with it
zest pith changed [--since REF]   which SYMBOLS this change touches + blast + coverage
zest pith tests <sym>             WHICH tests reach it — names you can run
zest pith bundle 'A B C'          several symbols in one pass
zest pith verify exists|calls|writes|cite …      PROVE it — exit 1 = REFUTED
zest pith apply <sym> --body-file F --check '<cmd>'   safe ONE-body edit, auto-rollback
zest pith edit --plan F --check '<cmd>'   WRITE THE CHANGE — atomic multi-edit:
      by symbol:  body <sym> · decl <sym> · insert <sym> · delete <sym>
                  move <sym> <path> · rename <old> <new>
      by path:    create <path> · prepend <path> · append <path> · lines <path>:A-B
      one op per line; new code goes in a <<< … >>> block, verbatim, no escaping
      body replaces the body NODE — braces included (a braceless block is wrapped)
      … --dry-run to preview · --path on any op to disambiguate a name

zest peel when|blame|suspects <sym>       history of its lines · owners · ranked culprits
zest peel regress --test '<cmd>' --symbol <sym>   driverless bisect, prints the hunks

zest rind why <service>           runtime state in one deterministic line

zest guide                        the full cheat-sheet, baked into the binary
```

Every command takes `--json`. Most take `--budget N` (rows), `--path <substr>` (scope —
use it on common names) and `--since <ref>` (only what changed since a git ref).

## Getting the call right — the four slips that produce a WRONG answer

1. **Call it from inside the repo.** Every tool scopes to the git toplevel, so a call made
   from a scratch or temp directory walks that directory instead and answers "not found"
   for the whole project. pith prints `0 source files under <dir>` when that happens —
   that line means NOTHING WAS SEARCHED, never that the symbol does not exist.
2. **Scope a homonym.** Resolution is per definition SITE; a bare query on a name defined
   twice answers as the union of them. `zest pith defs <name>` lists the namesakes,
   `--path <substr>` picks one, and every verb and every edit op takes it.
3. **`body <sym>` replaces the body NODE, braces included** — and only ever a real
   definition, never a prototype or a header declaration. A block that writes just the
   statements is wrapped for you. To change a signature or a declaration, use `decl`.
4. **Read the exit code before the text.** `0` found · `1` not-found / refuted / dead,
   which is an ANSWER and not a reason to re-ask grep · `2` the command itself was wrong,
   and the line printed names the fix. A tool that refuses has written nothing.

## Non-negotiable

- **Never cite a structural fact you did not prove.** `zest pith verify …` first. Exit
  1 = REFUTED — fix the claim, never ship it.
- **Never ship prose you did not prove.** After writing any `.md`, `zest grove check
  <file.md>`. It is `pith verify` for documentation.
- **Never Read a whole file** — `zest pith show <sym>` for one symbol, `zest pith outline
  <file>` for the map of a file, `zest pith read <file>:A-B` for a specific range.
- **Never hand-hunt a line number.** `zest pith at <file>:<line>` names the symbol; pipe
  the whole panic in with `at -`.
- **Trust exit codes everywhere:** `0` found/healthy/clean · `1` not-found/refuted/dead ·
  `2` usage error.
- **Write every change through `zest pith edit`.** Not `sed`, not a line-numbered patch,
  not one file at a time. The plan is resolved to AST byte ranges before a single byte is
  written (so a wrong name aborts with the tree untouched), the whole change lands at
  once, `--check "<build/test>"` runs once, and every file is restored if it fails. A
  half-landed change is the failure mode this exists to remove. `zest pith apply <sym>
  --body-file F` is the same engine for the one-body case.
- **Runtime, not code:** `zest rind why <service>` — one-line verdict before editing blind.
- **"It used to work":** `zest peel suspects <sym>` ranks the commits (seconds, no build);
  `zest peel regress --test '<cmd>' --symbol <sym>` proves it and prints the culprit's hunks.

For anything about how the code fits together — callers, callees, reachability, wiring,
membership, existence, blast radius, when it changed — **zest first, always.** For text
that is not code structure, grep is not a fallback, it is the right tool.
"#;

/// The pointer block written into CLAUDE.md / AGENTS.md, fenced by markers so it can be
/// detected (idempotent) and updated in place.
const MARK_START: &str = "<!-- zest:start -->";
const MARK_END: &str = "<!-- zest:end -->";
/// The block written into CLAUDE.md / AGENTS.md. This one is read at the start of EVERY
/// session, so it pays its context cost every time: it names all five tools and the one
/// command each, and defers the rest to `zest.md` and `zest guide`.
/// The block written into CLAUDE.md / AGENTS.md. That file is read at the start of EVERY
/// session and is usually pushed, so the block stays short: it only points at `zest.md`,
/// which carries the real brief and never leaves this machine.
fn pointer_block() -> String {
    format!(
        "{}\n\
## Code navigation — zest first\n\
This repo is set up for zest: deterministic AST + git code navigation. **Read [zest.md](zest.md) before exploring code**, then use `zest` — not grep/find/Read — for every structural question (callers, callees, reachability, blast radius, history), and `zest pith edit` for every code change.\n\
`zest.md` is local and git-excluded; if it is missing, run `zest install` (or read `zest guide`).\n\
{}",
        MARK_START, MARK_END
    )
}

/// `zest install` — drop `zest.md` into the current directory and wire a pointer into the
/// project's agent-instruction file so any agent working here is steered to zest.
/// An agent `zest install` knows how to wire: the instruction file it reads, the project
/// paths that say this repo uses it, and the directory it keeps under `$HOME` once it has
/// been run on this machine.
struct Agent {
    name: &'static str,
    file: &'static str,
    project: &'static [&'static str],
    home: &'static str,
}

/// Codex, Cursor and Copilot all read AGENTS.md; Claude Code and Gemini CLI do not, so
/// they get their own file.
const AGENTS: &[Agent] = &[
    Agent { name: "claude", file: "CLAUDE.md", project: &[".claude", "CLAUDE.md"], home: ".claude" },
    Agent { name: "gemini", file: "GEMINI.md", project: &[".gemini", "GEMINI.md"], home: ".gemini" },
    Agent { name: "codex", file: "AGENTS.md", project: &[".codex", "AGENTS.md"], home: ".codex" },
    Agent { name: "cursor", file: "AGENTS.md", project: &[".cursor", ".cursorrules"], home: ".cursor" },
    Agent { name: "copilot", file: ".github/copilot-instructions.md", project: &[".github/copilot-instructions.md"], home: "" },
    Agent { name: "windsurf", file: ".windsurfrules", project: &[".windsurf", ".windsurfrules"], home: ".codeium/windsurf" },
    Agent { name: "cline", file: ".clinerules", project: &[".clinerules"], home: "" },
];

/// Which instruction files to wire, and why. The first level that finds anything wins:
/// `--for` names the agents outright · the project already says which agents it uses
/// (their instruction files or config dirs) · this machine has run them (`~/.claude`, …)
/// · nothing is known, so AGENTS.md, the file most agents read.
fn detect(root: &Path, only: &[String]) -> Result<(Vec<&'static str>, String), String> {
    let mut files: Vec<&'static str> = Vec::new();
    let add = |f: &'static str, files: &mut Vec<&'static str>| {
        if !files.contains(&f) {
            files.push(f);
        }
    };
    if !only.is_empty() {
        for want in only {
            match AGENTS.iter().find(|a| a.name == want.as_str()) {
                Some(a) => add(a.file, &mut files),
                None => {
                    let known: Vec<&str> = AGENTS.iter().map(|a| a.name).collect();
                    return Err(format!("unknown agent `{}` (known: {})", want, known.join(", ")));
                }
            }
        }
        return Ok((files, "--for".to_string()));
    }
    let mut seen: Vec<&str> = Vec::new();
    for a in AGENTS {
        if a.project.iter().any(|p| root.join(p).exists()) {
            add(a.file, &mut files);
            seen.push(a.name);
        }
    }
    if !files.is_empty() {
        return Ok((files, format!("this project uses {}", seen.join(", "))));
    }
    if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
        for a in AGENTS {
            if !a.home.is_empty() && home.join(a.home).is_dir() {
                add(a.file, &mut files);
                seen.push(a.name);
            }
        }
    }
    if !files.is_empty() {
        return Ok((files, format!("this machine runs {}", seen.join(", "))));
    }
    Ok((vec!["AGENTS.md"], "no agent detected, AGENTS.md is the cross-agent default".to_string()))
}

/// The repo root when inside git — the brief belongs next to the instruction files, not
/// in whichever subdirectory `install` happened to run from — else the current directory.
fn install_root() -> std::path::PathBuf {
    std::process::Command::new("git")
        .args(["rev-parse", "--show-toplevel"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| std::path::PathBuf::from(String::from_utf8_lossy(&o.stdout).trim()))
        .unwrap_or_else(|| std::path::PathBuf::from("."))
}

/// `zest install [--for agent,…]` — write `zest.md` (local, never pushed) and point the
/// instruction file of every agent this project uses at it.
pub fn install(args: &[String]) -> i32 {
    let mut only: Vec<String> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--for" => match it.next() {
                Some(v) => only.extend(v.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty())),
                None => {
                    eprintln!("zest install: --for needs a value, e.g. --for claude,codex");
                    return 2;
                }
            },
            _ => {
                eprintln!("zest install: unknown argument `{}` (usage: zest install [--for claude,gemini,codex,cursor,copilot,windsurf,cline])", a);
                return 2;
            }
        }
    }
    let root = install_root();
    let (targets, why) = match detect(&root, &only) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("zest install: {}", e);
            return 2;
        }
    };

    // 1. zest.md — overwritten every time: it is generated, so it is always current.
    if let Err(e) = std::fs::write(root.join("zest.md"), ZEST_MD) {
        eprintln!("zest install: cannot write zest.md: {}", e);
        return 1;
    }
    println!("zest install: wrote zest.md");
    exclude_locally(&root, "zest.md");

    // 2. A pointer to it in each instruction file, refreshed in place when already there.
    println!("zest install: wiring {} ({})", targets.join(", "), why);
    let block = pointer_block();
    let mut wired = 0;
    for rel in targets {
        let mut path = root.join(rel);
        // `.clinerules` may be a directory of rule files rather than one file.
        if path.is_dir() {
            path = path.join("zest.md");
        }
        let new = match std::fs::read_to_string(&path) {
            Ok(cur) => match (cur.find(MARK_START), cur.find(MARK_END)) {
                (Some(s), Some(e)) if s < e => format!("{}{}{}", &cur[..s], block, &cur[e + MARK_END.len()..]),
                _ => format!("{}{}{}\n", cur, if cur.is_empty() || cur.ends_with('\n') { "\n" } else { "\n\n" }, block),
            },
            Err(_) => format!("{}\n", block),
        };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        match std::fs::write(&path, new) {
            Ok(()) => {
                println!("zest install: pointer in {}", path.strip_prefix(&root).unwrap_or(&path).display());
                wired += 1;
            }
            Err(e) => eprintln!("zest install: cannot write {}: {}", path.display(), e),
        }
    }
    println!("zest install: done — {} instruction file(s) point at zest.md.", wired);
    0
}

/// Is `path` (relative to `root`) in git's index?
fn is_tracked(root: &Path, path: &str) -> bool {
    std::process::Command::new("git")
        .current_dir(root)
        .args(["ls-files", "--error-unmatch", path])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|st| st.success())
        .unwrap_or(false)
}

/// Keep `entry` out of every commit through `.git/info/exclude` — the repo-local ignore
/// file git never pushes — so the ignore rule itself is not a change to commit either.
/// No-op outside git. A file git already tracks cannot be excluded, so that is said
/// instead of pretended.
fn exclude_locally(root: &Path, entry: &str) {
    let git_path = std::process::Command::new("git")
        .current_dir(root)
        .args(["rev-parse", "--git-path", "info/exclude"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| root.join(String::from_utf8_lossy(&o.stdout).trim()));
    let exclude = match git_path {
        Some(p) => p,
        None => return, // Not a git repo — nothing can be pushed.
    };
    if is_tracked(root, entry) {
        eprintln!("zest install: {} is tracked by git — `git rm --cached {}` to stop pushing it", entry, entry);
        return;
    }
    let cur = std::fs::read_to_string(&exclude).unwrap_or_default();
    if cur.lines().any(|l| l.trim().trim_start_matches('/') == entry) {
        return;
    }
    let mut out = cur;
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    out.push_str(&format!("/{}\n", entry));
    if let Some(dir) = exclude.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if std::fs::write(&exclude, out).is_ok() {
        println!("zest install: {} excluded locally (.git/info/exclude) — it is never pushed", entry);
    }
}

/// `zest completions <shell>` — print a completion script for bash / zsh / fish.
pub fn completions(shell: Option<&str>) -> i32 {
    match shell {
        Some("bash") => {
            print!("{}", BASH);
            0
        }
        Some("zsh") => {
            print!("{}", ZSH);
            0
        }
        Some("fish") => {
            print!("{}", FISH);
            0
        }
        _ => {
            eprintln!("zest completions <bash|zsh|fish>");
            2
        }
    }
}

/// `zest man` — show the manual page (installed by install.sh); if `man` or the page is
/// missing, fall back to the baked-in agent brief.
pub fn man() -> i32 {
    let ok = std::process::Command::new("man").arg("zest").status().map(|s| s.success()).unwrap_or(false);
    if ok {
        0
    } else {
        eprintln!("zest: man page not found (run ./install.sh, or `zest guide` for the brief).");
        1
    }
}

// ── completion scripts (first word = tool or symbol; pith has subcommands) ────

const BASH: &str = r#"# zest bash completion.  Source this file, or: eval "$(zest completions bash)"
_zest() {
    local cur prev
    cur="${COMP_WORDS[COMP_CWORD]}"
    local tools="grove magnus pith rind peel guide install completions man mcp --help --version"
    local pith_cmds="at outline read files ctx brief show defs sig refs reads callers calls callees writes members bundle dispatch path impact grep symbols expand trace big changed tests verify apply edit history cochange dead reachable"
    if [ "$COMP_CWORD" -eq 1 ]; then
        COMPREPLY=( $(compgen -W "$tools" -- "$cur") )
        return
    fi
    case "${COMP_WORDS[1]}" in
        pith) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "$pith_cmds" -- "$cur") ) ;;
        rind) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "why" -- "$cur") ) ;;
        peel) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "suspects when blame regress" -- "$cur") ) ;;
        grove) [ "$COMP_CWORD" -eq 2 ] && COMPREPLY=( $(compgen -W "map doc api stale check" -- "$cur") ) ;;
        completions) COMPREPLY=( $(compgen -W "bash zsh fish" -- "$cur") ) ;;
    esac
}
complete -F _zest zest
"#;

const ZSH: &str = r#"#compdef zest
# zest zsh completion.  Put in a dir on $fpath as _zest, or: eval "$(zest completions zsh)"
_zest() {
    local -a tools pith_cmds
    tools=(grove magnus pith rind peel guide install completions man mcp)
    pith_cmds=(at outline read files ctx brief show defs sig refs reads callers calls callees writes members bundle dispatch path impact grep symbols expand trace big changed tests verify apply edit history cochange dead reachable)
    if (( CURRENT == 2 )); then
        _describe -t tools 'zest tool or symbol' tools
        return
    fi
    case $words[2] in
        pith) (( CURRENT == 3 )) && _describe -t pith 'pith command' pith_cmds ;;
        rind) (( CURRENT == 3 )) && compadd why ;;
        peel) (( CURRENT == 3 )) && compadd suspects when blame regress ;;
        grove) (( CURRENT == 3 )) && compadd map doc api stale check ;;
        completions) compadd bash zsh fish ;;
    esac
}
_zest "$@"
"#;

const FISH: &str = r#"# zest fish completion.  Save as ~/.config/fish/completions/zest.fish, or:
#   zest completions fish | source
complete -c zest -f
complete -c zest -n '__fish_use_subcommand' -a 'grove magnus pith rind peel guide install completions man mcp' -d 'zest tool'
complete -c zest -n '__fish_seen_subcommand_from pith' -a 'at outline read files ctx brief show defs sig refs reads callers calls callees writes members bundle dispatch path impact grep symbols expand trace big changed tests verify apply edit history cochange dead reachable' -d 'pith command'
complete -c zest -n '__fish_seen_subcommand_from rind' -a 'why' -d 'runtime state'
complete -c zest -n '__fish_seen_subcommand_from peel' -a 'suspects when blame regress' -d 'regression finder'
complete -c zest -n '__fish_seen_subcommand_from grove' -a 'map doc api stale check' -d 'whole-repo tool'
complete -c zest -n '__fish_seen_subcommand_from completions' -a 'bash zsh fish' -d 'shell'
"#;
