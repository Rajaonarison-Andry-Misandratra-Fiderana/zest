//! grove CLI — thin shim over `grove::cli::run`, the same entry point the unified
//! `zest` multiplexer dispatches to for `zest grove …`.

fn main() {
    pith::restore_sigpipe();
    let args: Vec<String> = std::env::args().skip(1).collect();
    std::process::exit(grove::cli::run(&args));
}
