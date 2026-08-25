//! What KIND of project this is, and how to build, test and run it.
//!
//! `map` answers "what is this code"; this answers the question an agent asks in the
//! same breath — *and how do I do anything with it*. Nothing else in zest can say it,
//! because it is not in the AST: it is in the manifests, the build files and the CI
//! config, and every ecosystem writes it somewhere different.
//!
//! Detection is file-driven and deterministic — no network, no shelling out to a package
//! manager, no guessing from source contents. A manifest that exists is a fact; the
//! commands reported are the ones that manifest's ecosystem defines, plus, where the
//! manifest lists them itself (npm scripts, Makefile targets), the ones this project
//! actually declares.

use std::path::Path;

/// One ecosystem found at the repo root, with the commands it defines.
pub struct Toolchain {
    pub name: &'static str,
    pub manifest: String,
    pub build: Option<String>,
    pub test: Option<String>,
    pub run: Option<String>,
}

/// Everything about the project that is not code.
pub struct Project {
    pub chains: Vec<Toolchain>,
    /// Declared scripts/targets worth knowing about, already prefixed with their runner.
    pub scripts: Vec<String>,
    pub ci: Vec<String>,
    pub docs: Vec<String>,
    pub license: Option<String>,
    pub containers: Vec<String>,
}

impl Project {
    /// Nothing detected at all — a bare source tree. Worth saying explicitly rather than
    /// printing an empty section.
    pub fn is_empty(&self) -> bool {
        self.chains.is_empty() && self.ci.is_empty() && self.docs.is_empty() && self.license.is_none()
    }
}

fn exists(p: &str) -> bool {
    Path::new(p).exists()
}

fn first_existing(cands: &[&str]) -> Option<String> {
    cands.iter().find(|c| exists(c)).map(|c| c.to_string())
}

/// Read a small file at the repo root, or nothing. Manifests are tiny; a multi-megabyte
/// "package.json" is not one worth parsing.
fn read_small(path: &str) -> Option<String> {
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() > 256 * 1024 {
        return None;
    }
    std::fs::read_to_string(path).ok()
}

/// The JavaScript package manager, decided by the lockfile that is actually present —
/// running `npm ci` in a pnpm repo is how a fresh agent wastes ten minutes.
fn js_runner() -> &'static str {
    if exists("pnpm-lock.yaml") {
        "pnpm"
    } else if exists("yarn.lock") {
        "yarn"
    } else if exists("bun.lockb") || exists("bun.lock") {
        "bun"
    } else {
        "npm"
    }
}

/// Script names from a package.json `"scripts"` block, in file order. A hand-rolled scan
/// rather than a JSON dependency: the block is flat, and grove ships no parser it does
/// not need.
fn npm_scripts(src: &str) -> Vec<String> {
    let start = match src.find("\"scripts\"") {
        Some(i) => i,
        None => return Vec::new(),
    };
    let open = match src[start..].find('{') {
        Some(i) => start + i + 1,
        None => return Vec::new(),
    };
    let mut depth = 1usize;
    let mut end = open;
    for (i, ch) in src[open..].char_indices() {
        match ch {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    end = open + i;
                    break;
                }
            }
            _ => {}
        }
    }
    let block = &src[open..end];
    let mut out = Vec::new();
    let mut rest = block;
    while let Some(q) = rest.find('"') {
        let after = &rest[q + 1..];
        let close = match after.find('"') {
            Some(c) => c,
            None => break,
        };
        let key = &after[..close];
        // key: value — skip past the value so its own quotes are not read as keys
        let tail = &after[close + 1..];
        let colon = match tail.find(':') {
            Some(c) => c,
            None => break,
        };
        let vstart = match tail[colon..].find('"') {
            Some(v) => colon + v + 1,
            None => break,
        };
        let vend = match tail[vstart..].find('"') {
            Some(v) => vstart + v,
            None => break,
        };
        if !key.is_empty() && !out.contains(&key.to_string()) {
            out.push(key.to_string());
        }
        rest = &tail[vend + 1..];
    }
    out
}

/// Phony-looking targets from a Makefile: a line starting at column 0 with `name:`.
fn make_targets(src: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in src.lines() {
        if line.starts_with([' ', '\t', '#', '.']) {
            continue;
        }
        let name = match line.split_once(':') {
            Some((n, rest)) if !rest.starts_with('=') => n.trim(),
            _ => continue,
        };
        if name.is_empty() || name.contains(['=', '$', '%', '(', ' ']) {
            continue;
        }
        if !out.contains(&name.to_string()) {
            out.push(name.to_string());
        }
    }
    out
}

/// Detect everything, in one pass over the repo root.
pub fn detect() -> Project {
    let mut chains: Vec<Toolchain> = Vec::new();
    let mut scripts: Vec<String> = Vec::new();

    if exists("Cargo.toml") {
        let workspace = read_small("Cargo.toml").map(|s| s.contains("[workspace]")).unwrap_or(false);
        chains.push(Toolchain {
            name: "Rust / cargo",
            manifest: "Cargo.toml".into(),
            build: Some(if workspace { "cargo build --release --workspace".into() } else { "cargo build --release".into() }),
            test: Some("cargo test".into()),
            run: Some("cargo run --".into()),
        });
    }
    if exists("package.json") {
        let r = js_runner();
        if let Some(src) = read_small("package.json") {
            for s in npm_scripts(&src) {
                scripts.push(format!("{} run {}", r, s));
            }
        }
        chains.push(Toolchain {
            name: "JavaScript / TypeScript",
            manifest: "package.json".into(),
            build: Some(format!("{} run build", r)),
            test: Some(format!("{} test", r)),
            run: Some(format!("{} start", r)),
        });
    }
    if exists("go.mod") {
        chains.push(Toolchain {
            name: "Go",
            manifest: "go.mod".into(),
            build: Some("go build ./...".into()),
            test: Some("go test ./...".into()),
            run: Some("go run .".into()),
        });
    }
    if let Some(m) = first_existing(&["pyproject.toml", "setup.py", "setup.cfg", "requirements.txt"]) {
        let (build, test) = if exists("poetry.lock") {
            (Some("poetry install".to_string()), Some("poetry run pytest".to_string()))
        } else if exists("uv.lock") {
            (Some("uv sync".to_string()), Some("uv run pytest".to_string()))
        } else if m == "requirements.txt" {
            (Some("pip install -r requirements.txt".to_string()), Some("pytest".to_string()))
        } else {
            (Some("pip install -e .".to_string()), Some("pytest".to_string()))
        };
        chains.push(Toolchain { name: "Python", manifest: m, build, test, run: None });
    }
    if exists("pom.xml") {
        chains.push(Toolchain {
            name: "Java / Maven",
            manifest: "pom.xml".into(),
            build: Some("mvn -q package".into()),
            test: Some("mvn test".into()),
            run: None,
        });
    }
    if let Some(m) = first_existing(&["build.gradle", "build.gradle.kts"]) {
        let w = if exists("gradlew") { "./gradlew" } else { "gradle" };
        chains.push(Toolchain {
            name: "Java / Gradle",
            manifest: m,
            build: Some(format!("{} build", w)),
            test: Some(format!("{} test", w)),
            run: Some(format!("{} run", w)),
        });
    }
    if exists("composer.json") {
        chains.push(Toolchain {
            name: "PHP / Composer",
            manifest: "composer.json".into(),
            build: Some("composer install".into()),
            test: Some(if exists("phpunit.xml") || exists("phpunit.xml.dist") { "vendor/bin/phpunit".into() } else { "composer test".into() }),
            run: None,
        });
    }
    if exists("Gemfile") {
        chains.push(Toolchain {
            name: "Ruby / Bundler",
            manifest: "Gemfile".into(),
            build: Some("bundle install".into()),
            test: Some(if exists("Rakefile") { "bundle exec rake test".into() } else { "bundle exec rspec".into() }),
            run: None,
        });
    }
    if let Some(m) = first_existing(&["*.sln"]).or_else(|| glob_one("*.csproj")) {
        chains.push(Toolchain {
            name: "C# / .NET",
            manifest: m,
            build: Some("dotnet build -c Release".into()),
            test: Some("dotnet test".into()),
            run: Some("dotnet run".into()),
        });
    }
    if exists("meson.build") {
        chains.push(Toolchain {
            name: "Meson",
            manifest: "meson.build".into(),
            build: Some("meson setup build && ninja -C build".into()),
            test: Some("meson test -C build".into()),
            run: None,
        });
    }
    if exists("CMakeLists.txt") {
        chains.push(Toolchain {
            name: "CMake",
            manifest: "CMakeLists.txt".into(),
            build: Some("cmake -B build && cmake --build build".into()),
            test: Some("ctest --test-dir build".into()),
            run: None,
        });
    }
    if let Some(m) = first_existing(&["Makefile", "makefile", "GNUmakefile"]) {
        if let Some(src) = read_small(&m) {
            let targets = make_targets(&src);
            let pick = |names: &[&str]| names.iter().find(|n| targets.iter().any(|t| t == *n)).map(|n| format!("make {}", n));
            chains.push(Toolchain {
                name: "Make",
                manifest: m,
                build: pick(&["build", "all"]),
                test: pick(&["test", "check"]),
                run: pick(&["run", "start"]),
            });
            for t in targets.into_iter().take(12) {
                let cmd = format!("make {}", t);
                if !scripts.contains(&cmd) {
                    scripts.push(cmd);
                }
            }
        }
    }

    let ci = ci_files();
    let docs = doc_files();
    let license = first_existing(&["LICENSE", "LICENSE.md", "LICENCE", "COPYING", "LICENSE.txt"]);
    let containers = [
        "Dockerfile",
        "docker-compose.yml",
        "docker-compose.yaml",
        "compose.yaml",
        "Containerfile",
        "flake.nix",
        "shell.nix",
        "default.nix",
        "devbox.json",
        ".devcontainer/devcontainer.json",
    ]
    .iter()
    .filter(|p| exists(p))
    .map(|p| p.to_string())
    .collect();

    Project { chains, scripts, ci, docs, license, containers }
}

/// One file matching a root-level `*.ext` pattern, alphabetically first so the answer is
/// stable. Only the trailing-extension form is supported — that is all the callers need.
fn glob_one(pat: &str) -> Option<String> {
    let ext = pat.strip_prefix("*.")?;
    let mut hits: Vec<String> = std::fs::read_dir(".")
        .ok()?
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            let name = p.file_name()?.to_str()?.to_string();
            (p.extension().and_then(|x| x.to_str()) == Some(ext)).then_some(name)
        })
        .collect();
    hits.sort();
    hits.into_iter().next()
}

/// CI definitions, by the path each provider fixes. A repo with no CI is a fact worth
/// reporting: it says what "green" means here — nothing automatic.
fn ci_files() -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(rd) = std::fs::read_dir(".github/workflows") {
        let mut names: Vec<String> = rd
            .flatten()
            .filter_map(|e| e.file_name().to_str().map(|s| format!(".github/workflows/{}", s)))
            .filter(|s| s.ends_with(".yml") || s.ends_with(".yaml"))
            .collect();
        names.sort();
        out.extend(names.into_iter().take(4));
    }
    for p in [".gitlab-ci.yml", ".circleci/config.yml", "Jenkinsfile", ".travis.yml", "azure-pipelines.yml", ".woodpecker.yml", ".drone.yml"] {
        if exists(p) {
            out.push(p.to_string());
        }
    }
    out
}

/// The documents a newcomer is expected to read, in the order they should be read.
fn doc_files() -> Vec<String> {
    let mut out = Vec::new();
    for p in ["README.md", "README.rst", "README", "CONTRIBUTING.md", "ARCHITECTURE.md", "CHANGELOG.md", "AGENTS.md", "CLAUDE.md"] {
        if exists(p) {
            out.push(p.to_string());
        }
    }
    if Path::new("docs").is_dir() {
        out.push("docs/".to_string());
    }
    out
}
