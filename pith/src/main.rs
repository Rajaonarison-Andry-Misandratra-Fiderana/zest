//! pith — token-cheap, AST-aware code search for AI agents.
//!
//! Thin shim over `pith::cli::run`; the same entry point the unified `zest`
//! multiplexer dispatches to. All logic lives in the library so both the
//! standalone `pith` binary and `zest pith …` share one code path.

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(pith::cli::run(&args));
}
