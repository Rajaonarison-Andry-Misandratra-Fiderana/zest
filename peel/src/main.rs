//! peel CLI — thin shim over `peel::cli::run`, the same entry point the unified
//! `zest` multiplexer dispatches to for `zest peel …`.

fn main() {
    pith::restore_sigpipe();
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(peel::cli::run(&args));
}
